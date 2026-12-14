/**
 * The app's side of a public link: the path it calls for a take or an asset, the link it reads
 * back, and the embed code it copies from the oEmbed answer.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { MAX_SHARE_TITLE, sharePath, toEmbedCode, toShareLink } from '../../src/lib/shareLinks';

const LINK = {
  id: '6f1d2e3c-4b5a-4c6d-8e7f-9a0b1c2d3e4f',
  url: 'https://looptake.com/s/Xq3t9LkA0bPz7wRm2YcV1g',
  embedUrl: 'https://looptake.com/embed/Xq3t9LkA0bPz7wRm2YcV1g',
  title: 'Fox in the snow',
  showPrompt: true,
  createdAt: '2026-10-30T09:12:00Z',
};

test('a take and an asset each have their own share path', () => {
  assert.equal(sharePath({ kind: 'take', id: 'a/b' }), '/api/v1/lab/items/a%2Fb/share');
  assert.equal(sharePath({ kind: 'asset', id: 'c' }), '/api/v1/assets/c/share');
  assert.equal(MAX_SHARE_TITLE, 120);
});

test('the link is read back, and null or a partial answer is no link', () => {
  assert.deepEqual(toShareLink(LINK), { id: LINK.id, url: LINK.url, embedUrl: LINK.embedUrl, title: LINK.title, showPrompt: true });
  assert.equal(toShareLink(null), null);
  assert.equal(toShareLink({ ...LINK, url: '' }), null);
  assert.equal(toShareLink({ ...LINK, showPrompt: 'yes' })?.showPrompt, false);
});

test('the embed code is the iframe of the oEmbed answer, and an answer without one has none', () => {
  const html = `<iframe src="${LINK.embedUrl}" width="338" height="640" title="Fox in the snow" style="border:0"></iframe>`;
  assert.equal(toEmbedCode({ version: '1.0', type: 'video', html }), html);
  assert.equal(toEmbedCode({ error: 'No share at that URL.' }), null);
  assert.equal(toEmbedCode({ html: '<script>alert(1)</script>' }), null);
  assert.equal(toEmbedCode(null), null);
});
