/** The engagement rate: by views, by followers, and the action behind it. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { ACTIONS, engagement, percentLabel } from '../../../src/lib/tools/engagement';

const POST = { views: 20_000, followers: 5_000, likes: 800, comments: 40, shares: 100, saves: 60 };

test('the rate is every action over views and over followers', () => {
  const result = engagement(POST);
  assert.equal(result.total, 1000);
  assert.equal(result.byViews, 5);
  assert.equal(result.byFollowers, 20);
  assert.equal(result.reach, 4);
  assert.deepEqual(result.top, { action: 'likes', share: 80 });
});

test('a missing base gives no rate, not infinity', () => {
  const result = engagement({ ...POST, views: 0, followers: 0 });
  assert.equal(result.byViews, null);
  assert.equal(result.byFollowers, null);
  assert.equal(result.reach, null);
});

test('no actions is a zero rate with no top action', () => {
  const none = Object.fromEntries(ACTIONS.map((action) => [action, 0])) as Record<(typeof ACTIONS)[number], number>;
  const result = engagement({ ...POST, ...none });
  assert.equal(result.byViews, 0);
  assert.equal(result.top, null);
});

test('a percent has one decimal, or two below one', () => {
  assert.equal(percentLabel(4.24), '4.2%');
  assert.equal(percentLabel(5), '5%');
  assert.equal(percentLabel(0.246), '0.25%');
  assert.equal(percentLabel(0), '0%');
});
