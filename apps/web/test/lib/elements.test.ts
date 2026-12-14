/**
 * The mention input's helpers: they must find the same mentions the server resolves
 * (`looptake_core::element::mention`), so the chips under a prompt are the elements the run gets.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ELEMENT_KINDS,
  KIND_LABELS,
  VIEWS,
  VIEW_LABELS,
  activeMention,
  insertMention,
  mentionedHandles,
  suggest,
  toElement,
} from '../../src/lib/elements';
import type { Element } from '../../src/lib/elements';

function element(handle: string, name: string): Element {
  const raw = { id: `id-${handle}`, kind: 'character', handle, name, workspaceId: 'w', version: 1, currentVersion: 1 };
  const read = toElement(raw);
  assert.ok(read);
  return read;
}

test('mentions are found as the server finds them', () => {
  assert.deepEqual(mentionedHandles('@Mina in @kitchen, holding @mug.'), ['mina', 'kitchen', 'mug']);
  assert.deepEqual(mentionedHandles('(@mina) and "@mug" and @mina'), ['mina', 'mug']);
  for (const none of ['mail mina@example.com', 'https://example.com/@mina', '@m alone', '@1mina', '@minaé', 'a@@mina', '\\@mina', '']) {
    assert.deepEqual(mentionedHandles(none), [], none);
  }
});

test('the mention at the caret is the @ and the letters before the caret', () => {
  assert.deepEqual(activeMention('hello @mi', 9), { start: 6, query: 'mi' });
  assert.deepEqual(activeMention('@', 1), { start: 0, query: '' });
  assert.deepEqual(activeMention('a @Mina b', 7), { start: 2, query: 'mina' });
  assert.equal(activeMention('mail a@b', 8), null, 'inside an address');
  assert.equal(activeMention('hello mi', 8), null, 'no @');
  assert.equal(activeMention('@1x', 3), null, 'a handle starts with a letter');
  assert.equal(activeMention('\\@mina', 6), null, 'escaped');
});

test('inserting a mention replaces what was typed and adds one space', () => {
  assert.deepEqual(insertMention('see @mi', 4, 7, 'mina'), { text: 'see @mina ', caret: 10 });
  assert.deepEqual(insertMention('@mi waves', 0, 3, 'mina'), { text: '@mina waves', caret: 5 });
  assert.deepEqual(insertMention('@miXX now', 0, 3, 'mina'), { text: '@mina now', caret: 5 });
});

test('suggestions put handle matches before name matches and cap the list', () => {
  const all = [element('kitchen', 'The kitchen'), element('mina', 'Mina Park'), element('park', 'Central park'), element('mug', 'Red mug')];
  assert.deepEqual(suggest(all, 'pa').map((e) => e.handle), ['park', 'mina']);
  assert.deepEqual(suggest(all, 'm').map((e) => e.handle), ['mina', 'mug']);
  assert.equal(suggest(all, '', 2).length, 2);
  assert.deepEqual(suggest(all, 'zz'), []);
});

test('an answer is read field by field and a bad one is refused', () => {
  const read = toElement({
    id: 'e1',
    kind: 'location',
    handle: 'kitchen',
    name: 'The kitchen',
    images: [{ url: 'https://cdn.example.com/k.png', view: 'wide' }, { url: 'x', view: 'nope' }],
    voice: { source: 'stock', model: 'm', voice: 'v' },
    consentPermitsRender: true,
  });
  assert.equal(read?.images.length, 1);
  assert.equal(read?.voice?.source, 'stock');
  assert.equal(toElement({ id: 'e2', kind: 'set', handle: 'x1', name: 'X' }), null);
  assert.equal(ELEMENT_KINDS.length, Object.keys(KIND_LABELS).length);
  assert.equal(VIEWS.length, Object.keys(VIEW_LABELS).length);
});
