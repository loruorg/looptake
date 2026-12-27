/** The safe zones: the covered areas of each app, and whether a text box is clear of them. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { FRAME, SAFE_ZONES, coveredAreas, insideFrame, isClear } from '../../../src/lib/tools/safeZones';

const zone = (id: string) => SAFE_ZONES.find((entry) => entry.id === id)!;

test('Reels margins are the published 14, 35 and 6 percent of the frame', () => {
  const { top, bottom, left, right } = zone('reels').margins;
  assert.equal(top, Math.round(FRAME.height * 0.14));
  assert.equal(bottom, Math.round(FRAME.height * 0.35));
  assert.equal(left, Math.round(FRAME.width * 0.06));
  assert.equal(right, left);
});

test('the covered areas stay in the frame and do not overlap', () => {
  for (const entry of SAFE_ZONES) {
    const areas = coveredAreas(entry);
    for (const [i, a] of areas.entries()) {
      assert.ok(a.width > 0 && a.height > 0 && a.x >= 0 && a.y >= 0, entry.id);
      assert.ok(a.x + a.width <= FRAME.width && a.y + a.height <= FRAME.height, entry.id);
      for (const b of areas.slice(i + 1)) {
        const apart = a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
        assert.ok(apart, `${entry.id}: two areas overlap`);
      }
    }
  }
});

test('a box that touches a covered area only at its edge is clear', () => {
  const { margins } = zone('shorts');
  const box = { x: margins.left, y: margins.top, width: 840, height: 960 };
  assert.ok(isClear(box, zone('shorts')));
  assert.ok(!isClear({ ...box, x: box.x - 1 }, zone('shorts')));
  assert.ok(!isClear({ ...box, height: 961 }, zone('shorts')));
});

test('the TikTok button column covers the right side only from its start', () => {
  const box = { x: 700, y: 300, width: 200, height: 200 };
  assert.ok(isClear(box, zone('tiktok')));
  assert.ok(!isClear({ ...box, y: 900 }, zone('tiktok')));
  assert.ok(isClear({ ...box, y: 900 }, zone('reels')));
});

test('a box dragged out of the frame comes back to its edge', () => {
  assert.deepEqual(insideFrame({ x: -40, y: 5000, width: 200, height: 100 }), { x: 0, y: 1820, width: 200, height: 100 });
  assert.deepEqual(insideFrame({ x: 10.4, y: 20.6, width: 200, height: 100 }), { x: 10, y: 21, width: 200, height: 100 });
});
